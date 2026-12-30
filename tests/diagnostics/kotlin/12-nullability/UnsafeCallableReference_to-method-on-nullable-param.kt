//! verdict: kotlinc 2.5.0 reject h=ec29413c555e66d3 UNSAFE_CALLABLE_REFERENCE@7:25
//! tests: K12011 to-method-on-nullable-param
class Greeter {
    fun greet(): String = "hi"
}

fun f(g: Greeter?) = g::greet
                  // ^ K12011
