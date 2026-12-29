//! verdict: kotlinc 2.4.20 accept h=60e25294d01bb1c4
//! expect: none
//! tests: K15001 statement-opt-in
// An `@OptIn` on a statement or a local declaration covers the uses in it.
@RequiresOptIn(level = RequiresOptIn.Level.ERROR)
annotation class Unstable

@Unstable
val unstableValue: Int = 1

class Config {
    var value: Int = 0
}

fun assignment(config: Config) {
    @OptIn(Unstable::class)
    config.value = unstableValue
}

fun localDeclaration(): Int {
    @OptIn(Unstable::class)
    val value = unstableValue
    return value
}
