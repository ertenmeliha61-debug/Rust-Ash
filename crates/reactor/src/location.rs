/// Where something was written. The macros fill it in, and tools show it.
///
/// It says nothing about what a definition means, so it is not a part of comparisons.
#[derive(Clone, Copy, Debug)]
pub struct Location {
    /// As `file!()` gives it.
    pub file: &'static str,
    pub line: u32,
    /// The text of the definition, as it was written. Only known in builds with debug assertions.
    pub code: Option<&'static str>,
}
