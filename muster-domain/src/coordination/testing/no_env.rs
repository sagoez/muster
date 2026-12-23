/// An environment naming nothing, whatever the test runner's holds.
#[must_use]
pub fn no_env(_key: &str) -> Option<String> {
    None
}
