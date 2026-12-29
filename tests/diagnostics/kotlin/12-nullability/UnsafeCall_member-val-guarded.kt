//! verdict: kotlinc 2.4.20 accept h=e6127f3e23b4e1e2
//! tests: K12004 member-val-guarded
//! expect: none
class C {
    val x: String? = null
    fun f(): Int {
        if (x != null) {
            return x.length
        }
        return 0
    }
}
