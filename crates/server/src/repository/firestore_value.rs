use serde_json::{json, Map, Value};

use crate::error::{ServerError, ServerResult};

/// Convert a `serde_json::Value` into a Firestore REST API v1 `Value` JSON object.
pub fn json_to_fs_value(v: &Value) -> Value {
    match v {
        Value::Null => json!({ "nullValue": Value::Null }),
        Value::Bool(b) => json!({ "booleanValue": b }),
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                json!({ "integerValue": i.to_string() })
            } else if let Some(u) = n.as_u64() {
                json!({ "integerValue": u.to_string() })
            } else if let Some(f) = n.as_f64() {
                json!({ "doubleValue": f })
            } else {
                json!({ "nullValue": Value::Null })
            }
        }
        Value::String(s) => json!({ "stringValue": s }),
        Value::Array(arr) => {
            let values: Vec<Value> = arr.iter().map(json_to_fs_value).collect();
            json!({ "arrayValue": { "values": values } })
        }
        Value::Object(map) => {
            let mut fields = Map::new();
            for (k, val) in map {
                fields.insert(k.clone(), json_to_fs_value(val));
            }
            json!({ "mapValue": { "fields": fields } })
        }
    }
}

/// Encode an RFC 3339 timestamp string as a Firestore `timestampValue`.
pub fn fs_timestamp(iso: &str) -> Value {
    json!({ "timestampValue": iso })
}

/// Encode an optional RFC 3339 timestamp as either `timestampValue` or `nullValue`.
pub fn fs_opt_timestamp(iso: Option<&str>) -> Value {
    match iso {
        Some(s) if !s.is_empty() => fs_timestamp(s),
        _ => json!({ "nullValue": Value::Null }),
    }
}

/// Encode a Base64-encoded byte sequence as a Firestore `bytesValue`.
pub fn fs_bytes(b64: &str) -> Value {
    json!({ "bytesValue": b64 })
}

/// Encode an optional Base64-encoded byte sequence as either `bytesValue` or `nullValue`.
pub fn fs_opt_bytes(b64: Option<&str>) -> Value {
    match b64 {
        Some(s) if !s.is_empty() => fs_bytes(s),
        _ => json!({ "nullValue": Value::Null }),
    }
}

/// Encode a Firestore `fields` map from a serde_json Object, promoting specified field names
/// to Firestore `timestampValue` (for proper range queries and `serverTimestamp` ordering).
pub fn object_to_fs_fields(obj: &Map<String, Value>, timestamp_fields: &[&str]) -> Map<String, Value> {
    let mut fields = Map::new();
    for (k, v) in obj {
        if timestamp_fields.contains(&k.as_str()) {
            match v {
                Value::String(s) if !s.is_empty() => {
                    fields.insert(k.clone(), fs_timestamp(s));
                }
                _ => {
                    fields.insert(k.clone(), json!({ "nullValue": Value::Null }));
                }
            }
        } else {
            fields.insert(k.clone(), json_to_fs_value(v));
        }
    }
    fields
}

/// Convert a Firestore REST API v1 `Value` JSON object back into a standard `serde_json::Value`.
pub fn fs_value_to_json(fs_val: &Value) -> Value {
    let Some(obj) = fs_val.as_object() else {
        return Value::Null;
    };
    if obj.contains_key("nullValue") {
        return Value::Null;
    }
    if let Some(b) = obj.get("booleanValue").and_then(|v| v.as_bool()) {
        return Value::Bool(b);
    }
    if let Some(s) = obj.get("stringValue").and_then(|v| v.as_str()) {
        return Value::String(s.to_string());
    }
    if let Some(b64) = obj.get("bytesValue").and_then(|v| v.as_str()) {
        return Value::String(b64.to_string());
    }
    if let Some(ts) = obj.get("timestampValue").and_then(|v| v.as_str()) {
        return Value::String(normalize_fs_timestamp(ts));
    }
    if let Some(iv) = obj.get("integerValue") {
        if let Some(s) = iv.as_str() {
            if let Ok(n) = s.parse::<i64>() {
                return json!(n);
            }
        } else if let Some(n) = iv.as_i64() {
            return json!(n);
        }
    }
    if let Some(dv) = obj.get("doubleValue").and_then(|v| v.as_f64()) {
        return json!(dv);
    }
    if let Some(arr) = obj.get("arrayValue").and_then(|v| v.as_object()) {
        let items = arr
            .get("values")
            .and_then(|v| v.as_array())
            .map(|a| a.iter().map(fs_value_to_json).collect::<Vec<_>>())
            .unwrap_or_default();
        return Value::Array(items);
    }
    if let Some(map_val) = obj.get("mapValue").and_then(|v| v.as_object()) {
        let mut out = Map::new();
        if let Some(fields) = map_val.get("fields").and_then(|v| v.as_object()) {
            for (k, v) in fields {
                out.insert(k.clone(), fs_value_to_json(v));
            }
        }
        return Value::Object(out);
    }
    if let Some(r) = obj.get("referenceValue").and_then(|v| v.as_str()) {
        return Value::String(r.to_string());
    }
    Value::Null
}

/// Convert a Firestore `Document` JSON (`{ "name": "...", "fields": { ... } }`) into a flat JSON Object.
pub fn fs_document_to_json(doc: &Value) -> ServerResult<(String, Map<String, Value>)> {
    let name = doc
        .get("name")
        .and_then(|v| v.as_str())
        .ok_or_else(|| ServerError::Upstream("Firestore document missing 'name'".into()))?;
    let doc_id = name
        .rsplit('/')
        .next()
        .unwrap_or("")
        .to_string();

    let mut map = Map::new();
    if let Some(fields) = doc.get("fields").and_then(|v| v.as_object()) {
        for (k, v) in fields {
            map.insert(k.clone(), fs_value_to_json(v));
        }
    }
    Ok((doc_id, map))
}

/// Normalize Firestore's RFC 3339 timestamps to canonical UTC ISO while **preserving sub-millisecond
/// microsecond/nanosecond precision** when non-zero!
///
/// Preserving full precision is critical for Firestore `startAt` cursor pagination: Firestore
/// `REQUEST_TIME` writes microsecond timestamps (e.g. `.123456Z`). Floor-truncating to `.123Z`
/// makes `startAt(.123000Z, doc_id, before=false)` strictly less than `(.123456Z, doc_id)`,
/// causing infinite pagination loops and perpetual duplicate pulls.
pub fn normalize_fs_timestamp(raw: &str) -> String {
    if let Ok(dt) = chrono::DateTime::parse_from_rfc3339(raw) {
        let utc = dt.with_timezone(&chrono::Utc);
        let subsec = utc.timestamp_subsec_nanos();
        if subsec % 1_000_000 == 0 {
            return core_rs::time::format_utc_iso(utc);
        } else if subsec % 1_000 == 0 {
            return utc.format("%Y-%m-%dT%H:%M:%S%.6fZ").to_string();
        } else {
            return utc.format("%Y-%m-%dT%H:%M:%S%.9fZ").to_string();
        }
    }
    raw.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn firestore_value_roundtrip() {
        let src = json!({
            "id": "01JF1234567890123456789012",
            "count": 42,
            "pinned": true,
            "tags": ["工具", "工具/笔记"],
            "flags": { "is_pinned": "2026-12-12T00:00:00.000Z" },
            "deleted_at": null,
            "server_updated_at": "2026-12-12T10:00:00.123456Z"
        });
        let fields = object_to_fs_fields(
            src.as_object().unwrap(),
            &["server_updated_at", "deleted_at"],
        );
        assert_eq!(
            fields["server_updated_at"],
            json!({ "timestampValue": "2026-12-12T10:00:00.123456Z" })
        );
        assert_eq!(fields["deleted_at"], json!({ "nullValue": null }));

        let fake_doc = json!({
            "name": "projects/p/databases/(default)/documents/memos/01JF1234567890123456789012",
            "fields": fields,
        });
        let (doc_id, decoded) = fs_document_to_json(&fake_doc).unwrap();
        assert_eq!(doc_id, "01JF1234567890123456789012");
        assert_eq!(decoded["count"], json!(42));
        assert_eq!(decoded["pinned"], json!(true));
        assert_eq!(decoded["tags"], json!(["工具", "工具/笔记"]));
        assert_eq!(
            decoded["server_updated_at"],
            json!("2026-12-12T10:00:00.123456Z")
        );
        assert_eq!(decoded["deleted_at"], Value::Null);
        assert_eq!(
            normalize_fs_timestamp("2026-12-12T10:00:00Z"),
            "2026-12-12T10:00:00.000Z"
        );
        assert_eq!(
            normalize_fs_timestamp("2026-12-12T10:00:00.123456789Z"),
            "2026-12-12T10:00:00.123456789Z"
        );
        let b_val = fs_bytes("AQIDBA==");
        assert_eq!(b_val, json!({ "bytesValue": "AQIDBA==" }));
        assert_eq!(fs_value_to_json(&b_val), json!("AQIDBA=="));
        assert_eq!(fs_opt_bytes(None), json!({ "nullValue": null }));
    }
}
