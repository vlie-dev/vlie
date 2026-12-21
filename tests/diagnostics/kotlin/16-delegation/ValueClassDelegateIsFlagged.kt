@JvmInline
value class Meters(val v: Int)

class Wrapper(m: Meters) : Meters by m
                        // ^^^^^^ K16001
