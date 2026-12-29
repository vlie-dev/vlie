//! tests: K16001 value-class
@JvmInline
value class Meters(val v: Int)

class Wrapper(m: Meters) : Meters by m
                        // ^^^^^^ K16001
                        // ^^^^^^ K13016
