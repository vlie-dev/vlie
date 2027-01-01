//! enable: K20003
//! tests: K21002 dead-code-after-jump
//! tests: K21001 read-in-dead-code
fun afterReturn(): Int {
    val x: Int
    val y: Int
    y = 1
    return y
    //~v K20003
    y = 2
 //~^ K21002
    return x
 //~^ K21001
}
