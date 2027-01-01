//! enable: K20003
fun f(): Int {
    return 1
    val x = 2
         // ^ K20003 after-return
}
