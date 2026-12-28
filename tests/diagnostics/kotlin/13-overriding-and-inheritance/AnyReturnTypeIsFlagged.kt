//! tests: K13007 any-member
//! verdict: kotlinc 2.4.20 reject h=db0bfa20122e6360 RETURN_TYPE_MISMATCH_ON_OVERRIDE@4:30 RETURN_TYPE_MISMATCH_ON_OVERRIDE@6:30 RETURN_TYPE_MISMATCH_ON_OVERRIDE@8:39
class Wrong {
    override fun hashCode(): String = ""
//               ^^^^^^^^ K13007
    override fun toString(): Int = 0
//               ^^^^^^^^ K13007
    override fun equals(other: Any?): Int = 0
//               ^^^^^^ K13007
}

class Right {
    override fun hashCode(): Int = 1
    override fun toString(): Nothing = TODO()
    override fun equals(other: Any?): Boolean = false
}
