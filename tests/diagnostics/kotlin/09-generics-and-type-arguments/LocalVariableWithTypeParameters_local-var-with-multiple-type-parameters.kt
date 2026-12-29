//! verdict: kotlinc 2.4.20 reject h=3c48a16741333bd1 LOCAL_VARIABLE_WITH_TYPE_PARAMETERS@4:9
//! tests: K09005 local-var-with-multiple-type-parameters
fun g() {
    var <A, B> count: Int = 1
     // ^^^^^^ K09005
}
