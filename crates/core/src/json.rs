use serde::Serialize;

/// This workspace's own types as JSON.
#[must_use]
pub fn to_string<T: Serialize + ?Sized>(value: &T) -> String {
    infallible(serde_json::to_string(value))
}

/// [`to_string`], indented by two spaces.
#[must_use]
pub fn to_string_pretty<T: Serialize + ?Sized>(value: &T) -> String {
    infallible(serde_json::to_string_pretty(value))
}

#[expect(clippy::expect_used, reason = "own types key maps by strings or dates and have no fallible serializer")]
fn infallible(json: serde_json::Result<String>) -> String {
    json.expect("the workspace's own types serialize")
}
