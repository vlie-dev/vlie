class Elem

fun g(xs: List<Elem>) {} //~ K05003 generic-and-nullable

fun g(ys: List<Elem>) {}
 // ^ K05003 generic-and-nullable

fun h(a: Elem?) {} //~ K05003 generic-and-nullable

fun h(b: Elem?) {}
 // ^ K05003 generic-and-nullable
