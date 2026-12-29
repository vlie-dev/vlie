//! verdict: kotlinc 2.4.20 reject h=9eb82f8d9f93d881 OPT_IN_USAGE_ERROR@27:5 OPT_IN_USAGE_ERROR@33:24 OPT_IN_USAGE_ERROR@40:25
//! tests: K15001 local-scope-opt-in
// An opt-in on a local function, a lambda's statement, an anonymous object's
// member or the primary constructor covers the uses in it and no others.
@RequiresOptIn(level = RequiresOptIn.Level.ERROR)
annotation class Unstable

@Unstable
fun unstable(): Int = 1

open class Base(val size: Int)

class Derived @OptIn(Unstable::class) constructor() : Base(unstable())

interface Task {
    fun execute(): Int
}

fun localFunction() {
    @OptIn(Unstable::class)
    fun accepted() {
        run { unstable() }
    }

    @Unstable
    fun propagated() = unstable()
    unstable()
//  ^^^^^^^^^^ K15001 beside-local-opt-in
}

val task = object : Task {
    @OptIn(Unstable::class) override fun execute(): Int = unstable()
    val refused: Int = unstable()
//                     ^^^^^^^^^^ K15001 beside-local-opt-in
}

fun lambdaStatement() = run {
    @OptIn(Unstable::class)
    println(unstable())
    val next: Int = 1 + unstable()
//                      ^^^^^^^^^^ K15001 beside-local-opt-in
    next
}
