//! options: -Xuse-fir-experimental-checkers
fun use(value: Any?) {}

fun forward(n: Int) {
    use(10..0) //~ K32002 range-runs-backward
    use(n in 10..1) //~ K32002 range-runs-backward
    use(' ' in 'b'..'a') //~ K32002 range-runs-backward
    use(0.0F in 0.02F..0.01F) //~ K32002 range-runs-backward
    use(0.0 in 0.02..0.01) //~ K32002 range-runs-backward
    use(5L..-1) //~ K32002 range-runs-backward
    use(1L..0) //~ K32002 range-runs-backward
    use(1.rangeTo(0)) //~ K32002 range-runs-backward
    use(10u..1u) //~ K32002 range-runs-backward
    use(10..+1) //~ K32002 range-runs-backward
    use(2..1 step 2) //~ K32002 range-runs-backward
    with(n) { use(1.rangeTo(0)) } //~ K32002 range-runs-backward
}

fun backward(n: Int) {
    use(1 downTo 2) //~ K32002 down-to-runs-upward
    use(-3 downTo 4) //~ K32002 down-to-runs-upward
    use(' ' in 'a' downTo 'b') //~ K32002 down-to-runs-upward
}

fun until(n: Int) {
    use(1 until 1) //~ K32002 until-has-no-elements
    use(4 until 3) //~ K32002 until-has-no-elements
    use(' ' in '7' until '7') //~ K32002 until-has-no-elements
    use(1u until 1u) //~ K32002 until-has-no-elements
}

fun rangeUntil() {
    use(0..<-1) //~ K32002 range-until-has-no-elements
    use(2..<2) //~ K32002 range-until-has-no-elements
    use(1..<1) //~ K32002 range-until-has-no-elements
    use(0.0 in 0.0 ..< 0.0) //~ K32002 range-until-has-no-elements
}
