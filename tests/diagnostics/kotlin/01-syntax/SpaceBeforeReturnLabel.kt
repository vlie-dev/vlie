//! verdict: kotlinc 2.4.20 reject h=06d70c1a5dfd37b8 SYNTAX@3:40 NOT_A_LOOP_LABEL@4:18 SYNTAX@4:23
fun first(values: List<Int>): Int {
    values.forEach { if (it > 0) return @forEach } //~ K01072 space-before-return-label
    while (true) break @done
    //~^ K01072 space-before-break-label
    //~^^ K19004 undefined-label
}
