//! tests: K32001 beside-suppression-annotation
// The members of a class are not in scope in its modifiers.
@Suppress("DIVISION_BY_ZERO")
class Header {
    annotation class Suppress(vararg val names: String)

    val covered = 1 / 0
}

class Body {
    annotation class Suppress(vararg val names: String)

    @Suppress("DIVISION_BY_ZERO") val other = 1 / 0
//                                            ^^^^^ K32001 beside-suppression-annotation
}

@Suppress(*kotlin.arrayOf("DIVISION_BY_ZERO")) val qualified = 1 / 0
@Suppress(names = /* names */ arrayOf("DIVISION_BY_ZERO")) val afterComment = 1 / 0
@Suppress(*arrayOf<String>("DIVISION_BY_ZERO")) val typeArguments = 1 / 0
@Suppress(*`arrayOf`("DIVISION_BY_ZERO")) val inBackticks = 1 / 0
