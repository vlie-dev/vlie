//! verdict: kotlinc 2.4.20 accept h=0905e3066bab93d3
fun f() {
    loop@ while (true) {
        loop@ while (true) {
//      ^^^^ K19008 nested-loops
            break@loop
        }
        break@loop
    }
}
