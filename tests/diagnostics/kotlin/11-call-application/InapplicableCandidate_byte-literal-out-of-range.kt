//! verdict: kotlinc 2.4.20 reject h=d826f6a77272462c ARGUMENT_TYPE_MISMATCH@5:25
//! tests: K11003 byte-literal-out-of-range
// A literal that doesn't fit the parameter's integral type is still an `Int`.
fun takeByte(b: Byte) {}
fun tooBig() { takeByte(300) }
            // ^^^^^^^^^^^^^ K11003 byte-literal-out-of-range
