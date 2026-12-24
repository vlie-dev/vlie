fun loopA() = loopB()
         // ^^^^^^^^^ K10001 mutual-recursion
fun loopB() = loopA()
         // ^^^^^^^^^ K10001 mutual-recursion
class C {
    companion object {
        fun m() { loopA() }
                //^^^^^^^ K10001 call-into-cycle
             // ^ K10001 call-into-cycle
    }
    class Nested {
        companion object {
            fun cyc() = cyc2()
                   // ^^^^^^^^ K10001 mutual-recursion
            fun cyc2() = cyc()
                    // ^^^^^^^ K10001 mutual-recursion
        }
    }
}
