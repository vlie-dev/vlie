class Greeter {
    fun greet(): String = "hi"
}

fun f(g: Greeter?) = g::greet
                  // ^ K12011
