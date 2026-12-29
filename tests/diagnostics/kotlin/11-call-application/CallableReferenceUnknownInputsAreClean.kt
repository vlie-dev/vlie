//! verdict: kotlinc 2.4.20 reject h=e425d41284b392eb UNRESOLVED_REFERENCE@8:25 NONE_APPLICABLE@12:37 UNRESOLVED_REFERENCE@17:14 UNRESOLVED_REFERENCE@18:16 UNRESOLVED_REFERENCE@20:27 UNRESOLVED_REFERENCE@21:36 CANNOT_INFER_PARAMETER_TYPE@22:10 CANNOT_INFER_PARAMETER_TYPE@22:10 UNRESOLVED_REFERENCE_WRONG_RECEIVER@22:10 INAPPLICABLE_CANDIDATE@22:19 INAPPLICABLE_CANDIDATE@23:17
//! tests: K11003 callable-ref-unknown-qualifier
//! tests: K11003 callable-ref-unknown-supertype
//! tests: K11003 callable-ref-unknown-input
fun takeIntFn(f: (Int) -> Int): Int = f(1)
fun takeStr(s: String): Int = s.length

class HasUnknownSuper : MissingBase() { //~ K06001
    fun over(i: Int): Int = i
    fun over(s: String): String = s
    fun insideUnknownSuper() {
        val x: (Boolean) -> Int = ::over
    }
}

fun test(
    missing: MissingType, //~ K06001
    list: List<MissingType>, //~ K06001
) {
    val a: (Int) -> Int = MissingType::foo //~ K06004
    val b: (Int) -> Int = missing::foo
    list.map(Int::inc)
    takeIntFn(::takeStr)
    //~^ K11003 callable-ref-recovery
}
