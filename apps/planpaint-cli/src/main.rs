//! Command-line interface for PlanPaint.
//! ADR 0005 permits only the `planpaint` facade as an internal production dependency.

fn main() {
    println!(
        "planpaint-cli {} - no commands yet",
        env!("CARGO_PKG_VERSION")
    );
}
