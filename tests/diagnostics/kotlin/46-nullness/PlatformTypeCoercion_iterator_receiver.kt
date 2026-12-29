//! tests: K46001 iterator-receiver
//! verdict: kotlinc 2.4.20 accept h=6473357ba365a4c0
fun f() {
    val list = java.util.Arrays.asList(1, 2)
    for (value in list) { //~ K46001 iterator-receiver
        println(value)
    }
}
