//! verdict: kotlinc 2.4.20 reject h=6ff6ca1bd2864a57 SYNTAX@3:13 SYNTAX@3:13 SYNTAX@4:15 SYNTAX@4:15
fun casts(x: Any) {
    use(x as) //~ K01053 missing-type
    use(x as? ) //~ K01053 missing-type
}

fun use(x: Any?) {}
