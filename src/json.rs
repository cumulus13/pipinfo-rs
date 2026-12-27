//! Lenient accessors over [`serde_json::Value`] for PyPI's loosely typed data.

pub use serde_json::Value;

pub trait ValueExt {
    /// The string value, or `""` for `null` and other types.
    fn text(&self) -> &str;
    /// Array items, or an empty slice.
    fn items(&self) -> &[Value];
    /// Object members in document order.
    fn members(&self) -> Box<dyn Iterator<Item = (&String, &Value)> + '_>;
}

impl ValueExt for Value {
    fn text(&self) -> &str {
        self.as_str().unwrap_or("")
    }

    fn items(&self) -> &[Value] {
        self.as_array().map(Vec::as_slice).unwrap_or_default()
    }

    fn members(&self) -> Box<dyn Iterator<Item = (&String, &Value)> + '_> {
        Box::new(self.as_object().into_iter().flatten())
    }
}
