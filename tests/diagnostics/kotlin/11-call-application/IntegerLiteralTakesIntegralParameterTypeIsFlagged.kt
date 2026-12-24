// A literal that doesn't fit the parameter's integral type is still an `Int`.
fun takeByte(b: Byte) {}
fun tooBig() { takeByte(300) }
            // ^^^^^^^^^^^^^ K11003 byte-literal-out-of-range
