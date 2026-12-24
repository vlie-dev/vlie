//! expect: none
class Code

class Dsl {
    fun sources(vararg sources: Code): Int = sources(sources.toList())

    fun sources(sources: List<Code>): Int = sources.size
}

fun classes(vararg names: String): Int = names.size

fun classesOf(vararg classes: String?): Int = classes(*classes.filterNotNull().toTypedArray())

fun named(name: String): Int = name.length

fun namedOf(named: String): Int = named(named)

fun invoked(named: (String) -> Int): Int = named("local")
