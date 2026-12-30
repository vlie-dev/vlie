//! verdict: kotlinc 2.5.0 accept h=3d3f17afa058bcd8
//! tests: K06004 bare-constructor-call-cross-file
//! expect: none
// ===== file: Plain.kt =====
class Plain
// ===== file: Caller.kt =====
fun caller() {
    Plain()
}
