//! verdict: kotlinc 2.4.20 reject h=37f90a6558b81fcd INAPPLICABLE_LATEINIT_MODIFIER@4:5
//! tests: K21001 lateinit-local
fun invalidLateinit(): String {
    lateinit val value: String //~ K02016
    return value
}
