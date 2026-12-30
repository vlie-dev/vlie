//! verdict: kotlinc 2.5.0 accept h=dece03e579942f5b UNNECESSARY_SAFE_CALL@7:21
//! tests: K12003 this-safe-call
//! expect: none
class Box {
    val id: Int = 0
    fun f() {
        val x = this?.id
    }
}
