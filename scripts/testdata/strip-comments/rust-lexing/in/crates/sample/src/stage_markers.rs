pub struct Page {
    pub form: Option<u32>,
    // stage4-only:begin
    /// Only the marker line above is kept.
    pub page_kind: Option<u32>,
    // stage4-only:end
}

pub fn run() -> u32 {
    // stage4-only:begin
    // The marker is kept, this note is not.
    let kind = 2;
    // stage4-only:end
    // stage4-only:begin a marker with more on the line is a comment
    kind
}
