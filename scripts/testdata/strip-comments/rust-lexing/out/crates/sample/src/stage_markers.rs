pub struct Page {
    pub form: Option<u32>,
    // stage4-only:begin
    pub page_kind: Option<u32>,
    // stage4-only:end
}

pub fn run() -> u32 {
    // stage4-only:begin
    let kind = 2;
    // stage4-only:end
    kind
}
