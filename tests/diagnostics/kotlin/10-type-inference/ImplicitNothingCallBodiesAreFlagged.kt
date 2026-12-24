// A function whose expression body is a call of type `Nothing` has the
// implicit return type `Nothing`, which kotlinc requires to be written.
fun todo() = TODO()
        // ^^^^^^^^ K10002 todo-body
class Outer { class Nested { fun failed() = error("x") } }
                                       // ^^^^^^^^^^^^ K10002 error-body
