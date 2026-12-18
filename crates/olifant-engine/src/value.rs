//! Typed cell values. Results are read in text form, so the server formats
//! everything (time zones, exact decimals, every type) and a type without a
//! decoder still shows exactly as Postgres prints it.

use tokio_postgres::types::{Kind, Type};

#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Null,
    Bool(bool),
    Int(i64),
    Float(f64),
    /// Exact decimal, kept as the digits Postgres printed.
    Numeric(String),
    Text(String),
    Bytes(Vec<u8>),
    Date(String),
    Time(String),
    Timestamp(String),
    /// Shown in the session time zone, as the server formatted it.
    TimestampTz(String),
    Interval(String),
    Uuid(String),
    Json(String),
    Array(String),
    Range(String),
    /// Any other type, as the server prints it.
    Other(String),
}

impl Value {
    pub fn is_null(&self) -> bool {
        matches!(self, Value::Null)
    }

    /// Text for display and copy. `None` for NULL, so callers decide how NULL looks.
    pub fn display(&self) -> Option<String> {
        Some(match self {
            Value::Null => return None,
            Value::Bool(b) => b.to_string(),
            Value::Int(i) => i.to_string(),
            Value::Float(f) if f.is_nan() => "NaN".to_string(),
            Value::Float(f) if f.is_infinite() => (if *f > 0.0 { "Infinity" } else { "-Infinity" }).to_string(),
            Value::Float(f) => f.to_string(),
            Value::Bytes(b) => {
                let mut s = String::from("\\x");
                for byte in b {
                    s.push_str(&format!("{byte:02x}"));
                }
                s
            }
            Value::Numeric(s)
            | Value::Text(s)
            | Value::Date(s)
            | Value::Time(s)
            | Value::Timestamp(s)
            | Value::TimestampTz(s)
            | Value::Interval(s)
            | Value::Uuid(s)
            | Value::Json(s)
            | Value::Array(s)
            | Value::Range(s)
            | Value::Other(s) => s.clone(),
        })
    }

    /// Right-aligned in the grid.
    pub fn is_numeric(&self) -> bool {
        matches!(self, Value::Int(_) | Value::Float(_) | Value::Numeric(_))
    }

    /// Decode one cell from its text form. `ty` is the column's type.
    pub fn from_text(ty: &Type, text: Option<&str>) -> Value {
        let Some(t) = text else { return Value::Null };
        if matches!(ty.kind(), Kind::Array(_)) {
            return Value::Array(t.to_string());
        }
        if matches!(ty.kind(), Kind::Range(_) | Kind::Multirange(_)) {
            return Value::Range(t.to_string());
        }
        match *ty {
            Type::BOOL => Value::Bool(t == "t" || t == "true"),
            Type::INT2 | Type::INT4 | Type::INT8 | Type::OID | Type::XID | Type::CID => {
                t.parse().map(Value::Int).unwrap_or_else(|_| Value::Other(t.to_string()))
            }
            Type::FLOAT4 | Type::FLOAT8 => t.parse().map(Value::Float).unwrap_or_else(|_| Value::Other(t.to_string())),
            Type::NUMERIC | Type::MONEY => Value::Numeric(t.to_string()),
            Type::BYTEA => match decode_hex_bytea(t) {
                Some(b) => Value::Bytes(b),
                None => Value::Other(t.to_string()),
            },
            Type::TEXT | Type::VARCHAR | Type::BPCHAR | Type::NAME | Type::CHAR | Type::XML => Value::Text(t.to_string()),
            Type::DATE => Value::Date(t.to_string()),
            Type::TIME | Type::TIMETZ => Value::Time(t.to_string()),
            Type::TIMESTAMP => Value::Timestamp(t.to_string()),
            Type::TIMESTAMPTZ => Value::TimestampTz(t.to_string()),
            Type::INTERVAL => Value::Interval(t.to_string()),
            Type::UUID => Value::Uuid(t.to_string()),
            Type::JSON | Type::JSONB => Value::Json(t.to_string()),
            _ if matches!(ty.kind(), Kind::Enum(_) | Kind::Domain(_)) => Value::Text(t.to_string()),
            _ => Value::Other(t.to_string()),
        }
    }
}

/// `bytea` in Postgres' default hex output: `\x0aff`.
fn decode_hex_bytea(t: &str) -> Option<Vec<u8>> {
    let hex = t.strip_prefix("\\x")?;
    if hex.len() % 2 != 0 {
        return None;
    }
    (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).ok()).collect()
}
