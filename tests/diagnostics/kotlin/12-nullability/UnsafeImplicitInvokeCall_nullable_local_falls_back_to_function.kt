//! tests: K12006 nullable-local-falls-back-to-function
//! expect: none
//! verdict: kotlinc 2.5.0 accept h=daf92c49c436bf11
fun f(): Int = 0

fun nominal(f: Function0<*>?): Int = f()
fun structural(f: (() -> String)?): Int = f()
