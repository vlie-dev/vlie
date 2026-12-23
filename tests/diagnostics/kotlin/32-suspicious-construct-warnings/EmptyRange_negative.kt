//! options: -Xuse-fir-experimental-checkers
//! tests: K32002 non-empty-or-non-literal-bounds
//! expect: none
const val TOP = 1

fun use(value: Any?) {}

fun nonEmpty(n: Int, m: Int) {
    use(1..2)
    use(1..1)
    use(1 until 2)
    use(5 downTo 1)
    use(3 downTo 3)
    use(0..<3)
    use(' ' in 'a'..'z')
    use(0.0 in 0.01..0.02)
    use(n..1)
    use(10..m)
    use(10..TOP)
    use(1.toByte()..0)
    use(-1.0..-2.0)
}
