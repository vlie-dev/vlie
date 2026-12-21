class Elem

fun g(xs: List<Elem>) {}

fun g(ys: List<Elem>) {}
 // ^ K05003

fun h(a: Elem?) {}

fun h(b: Elem?) {}
 // ^ K05003
