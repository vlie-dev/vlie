//! expect: none
//! tests: J06005 kotlin-internal-unknown-module
// ===== file: Sample.kt =====
class Sample {
    internal fun echo(): Int = 1
}
// ===== file: Calls.java =====
class Calls {
    void use(Sample x) {
        x.echo();
    }
}
