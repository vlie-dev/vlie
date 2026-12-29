//! verdict: kotlinc 2.4.20 reject h=2dd662d16d9c5cd5 LOCAL_VARIABLE_WITH_TYPE_PARAMETERS@4:9
//! tests: K09005 local-val-type-parameter
fun f() {
    val <T> x: Int = 0
     // ^^^ K09005
}
