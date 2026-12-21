//! The small schema language of command arguments and results (`contributes.commands`).
//!
//! A subset of JSON Schema with no references: `type` is one of `null`, `boolean`,
//! `integer`, `number`, `string`, `array` (with `items`) or `object` (with `properties`,
//! an optional `required` list of property names). An object accepts no property it does not
//! declare. Anything else in a schema is refused, so a schema never means something a
//! stricter reader would not.

use serde_json::Value;

/// Deepest nesting of a schema or a checked value.
pub const MAX_DEPTH: usize = 6;
/// Largest serialized arguments or result, in bytes.
pub const MAX_BYTES: usize = 64 * 1024;

/// Whether `schema` is a schema of this language.
pub fn check_schema(schema: &Value) -> Result<(), String> {
    schema_at(schema, 0)
}

fn schema_at(schema: &Value, depth: usize) -> Result<(), String> {
    if depth > MAX_DEPTH {
        return Err(format!("schemas nest at most {MAX_DEPTH} levels"));
    }
    let Some(fields) = schema.as_object() else {
        return Err("a schema is an object".to_owned());
    };
    let kind = fields
        .get("type")
        .and_then(Value::as_str)
        .ok_or_else(|| "a schema needs a `type`".to_owned())?;
    let allowed: &[&str] = match kind {
        "null" | "boolean" | "integer" | "number" | "string" => &["type"],
        "array" => &["type", "items"],
        "object" => &["type", "properties", "required"],
        other => return Err(format!("unknown type `{other}`")),
    };
    if let Some(extra) = fields.keys().find(|key| !allowed.contains(&key.as_str())) {
        return Err(format!("`{extra}` is not part of a `{kind}` schema"));
    }
    match kind {
        "array" => match fields.get("items") {
            Some(items) => schema_at(items, depth + 1)?,
            None => return Err("an `array` schema needs `items`".to_owned()),
        },
        "object" => {
            let empty = serde_json::Map::new();
            let properties = match fields.get("properties") {
                None => &empty,
                Some(value) => value
                    .as_object()
                    .ok_or_else(|| "`properties` is an object".to_owned())?,
            };
            for property in properties.values() {
                schema_at(property, depth + 1)?;
            }
            if let Some(required) = fields.get("required") {
                for name in required
                    .as_array()
                    .ok_or_else(|| "`required` is a list of names".to_owned())?
                {
                    let name = name
                        .as_str()
                        .ok_or_else(|| "`required` is a list of names".to_owned())?;
                    if !properties.contains_key(name) {
                        return Err(format!("`required` names `{name}`, which is not declared"));
                    }
                }
            }
        }
        _ => {}
    }
    Ok(())
}

/// Whether `value` fits `schema` (already checked), or why not.
pub fn validate(schema: &Value, value: &Value) -> Result<(), String> {
    check_value(schema, value, 0, "value")
}

fn check_value(schema: &Value, value: &Value, depth: usize, at: &str) -> Result<(), String> {
    if depth > MAX_DEPTH {
        return Err(format!("{at} nests too deeply"));
    }
    let kind = schema["type"].as_str().unwrap_or_default();
    let fits = match kind {
        "null" => value.is_null(),
        "boolean" => value.is_boolean(),
        "integer" => value.is_i64() || value.is_u64(),
        "number" => value.is_number(),
        "string" => value.is_string(),
        "array" => value.is_array(),
        "object" => value.is_object(),
        _ => false,
    };
    if !fits {
        return Err(format!("{at} is not a {kind}"));
    }
    match (kind, value) {
        ("array", Value::Array(items)) => {
            for (index, item) in items.iter().enumerate() {
                check_value(&schema["items"], item, depth + 1, &format!("{at}[{index}]"))?;
            }
        }
        ("object", Value::Object(fields)) => {
            let empty = serde_json::Map::new();
            let properties = schema["properties"].as_object().unwrap_or(&empty);
            for (name, field) in fields {
                let Some(declared) = properties.get(name) else {
                    return Err(format!("{at} has no property `{name}`"));
                };
                check_value(declared, field, depth + 1, &format!("{at}.{name}"))?;
            }
            if let Some(required) = schema["required"].as_array() {
                for name in required.iter().filter_map(Value::as_str) {
                    if !fields.contains_key(name) {
                        return Err(format!("{at} needs `{name}`"));
                    }
                }
            }
        }
        _ => {}
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn schemas_of_the_subset_are_accepted_and_others_refused() {
        let good = json!({ "type": "object", "required": ["path"], "properties": {
            "path": { "type": "string" }, "lines": { "type": "array", "items": { "type": "integer" } } } });
        assert!(check_schema(&good).is_ok());
        for bad in [
            json!("string"),
            json!({}),
            json!({ "type": "text" }),
            json!({ "type": "string", "pattern": "x" }),
            json!({ "type": "array" }),
            json!({ "type": "object", "required": ["x"] }),
            json!({ "type": "object", "properties": { "a": { "$ref": "#" } } }),
        ] {
            assert!(check_schema(&bad).is_err(), "{bad}");
        }
        let mut deep = json!({ "type": "null" });
        for _ in 0..8 {
            deep = json!({ "type": "array", "items": deep });
        }
        assert!(check_schema(&deep).is_err());
    }

    #[test]
    fn values_are_checked_against_their_schema() {
        let schema = json!({ "type": "object", "required": ["path"], "properties": {
            "path": { "type": "string" }, "line": { "type": "integer" } } });
        assert!(validate(&schema, &json!({ "path": "a.rs", "line": 3 })).is_ok());
        assert!(
            validate(&schema, &json!({ "line": 3 }))
                .unwrap_err()
                .contains("needs `path`")
        );
        assert!(
            validate(&schema, &json!({ "path": "a", "extra": 1 }))
                .unwrap_err()
                .contains("extra")
        );
        assert!(
            validate(&schema, &json!({ "path": "a", "line": 1.5 }))
                .unwrap_err()
                .contains("integer")
        );
        assert!(validate(&json!({ "type": "number" }), &json!(1.5)).is_ok());
        assert!(validate(&json!({ "type": "null" }), &json!(null)).is_ok());
    }
}
