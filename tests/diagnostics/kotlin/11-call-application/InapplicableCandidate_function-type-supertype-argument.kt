//! verdict: kotlinc 2.4.20 accept h=cedd51876033d348
//! tests: K11003 function-type-supertype-argument
//! expect: none
interface Box<T>

// `Handler` is a `Box<(String) -> Int>`, a function type as its supertype's
// argument, so kotlinc accepts it for a `Box<(String) -> Int>` parameter.
class Handler : Box<(String) -> Int>

fun takeSame(b: Box<(String) -> Int>) {}

fun run() {
    takeSame(Handler())
}
