//! verdict: kotlinc 2.4.20 reject h=60fbc8ff1c08ef1b ARGUMENT_TYPE_MISMATCH@5:17
//! tests: K11003 explicit-receiver
class Target { fun take(n: Int) {} }
fun use(target: Target) {
    target.take("text") //~ K11003
}
