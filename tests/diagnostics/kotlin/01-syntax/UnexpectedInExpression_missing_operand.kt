//! verdict: kotlinc 2.4.20 reject h=0b13534f5d87c9eb SYNTAX@5:9 SYNTAX@6:12 SYNTAX@7:18 SYNTAX@8:11 SYNTAX@12:10 SYNTAX@13:12 UNRESOLVED_REFERENCE@14:9 SYNTAX@14:10 SPREAD_OF_NULLABLE@15:9 SYNTAX@15:10 SYNTAX@16:15 SYNTAX@17:11 SYNTAX@20:30 SYNTAX@22:35 SYNTAX@24:42 SYNTAX@26:35 SYNTAX@30:18
// Each position that requires an expression reports the one it lacks once, at
// the token in its place, and that token stays for the construct around it.
fun conditions(x: Boolean) {
    if () {} //~ K01022 missing-operand
    while () {} //~ K01022 missing-operand
    do {} while () //~ K01022 missing-operand
    when () {} //~ K01022 missing-operand
}

fun operands(x: Int) {
    use(-) //~ K01022 missing-operand
    use(1 +) //~ K01022 missing-operand
    use(!, x) //~ K01022 missing-operand
    use(*) //~ K01022 missing-operand
    use("${1 +}") //~ K01022 missing-operand
    label@
} //~ K01022 missing-operand

fun parameterDefault(x: Int = ) {} //~ K01022 missing-operand

class PropertyDefault(val x: Int = , val y: Int) //~ K01022 missing-operand

class Delegate(x: Runnable) : Runnable by

fun lambdaDefault() = fun(x: Int = ): Int { return x } //~ K01022 missing-operand
//~^ K01022 missing-operand

fun jump(): Int {
    return outer@
} //~ K01022 missing-operand

fun use(vararg x: Any?) {}
