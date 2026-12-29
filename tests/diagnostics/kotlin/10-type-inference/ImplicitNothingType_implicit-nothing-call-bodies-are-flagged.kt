//! verdict: kotlinc 2.4.20 reject h=b565e26672b9fde9 IMPLICIT_NOTHING_RETURN_TYPE@5:5 IMPLICIT_NOTHING_RETURN_TYPE@7:34
//! tests: K10002 implicit-nothing-call-bodies-are-flagged
// A function whose expression body is a call of type `Nothing` has the
// implicit return type `Nothing`, which kotlinc requires to be written.
fun todo() = TODO()
        // ^^^^^^^^ K10002 todo-body
class Outer { class Nested { fun failed() = error("x") } }
                                       // ^^^^^^^^^^^^ K10002 error-body
