fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/planpaint.ico");
        res.set("ProductName", "PlanPaint");
        res.set("FileDescription", "PlanPaint Desktop");
        res.set("CompanyName", "PlanPaint");
        res.set("LegalCopyright", "MIT OR Apache-2.0");
        res.compile().expect("winresource");
    }
}
