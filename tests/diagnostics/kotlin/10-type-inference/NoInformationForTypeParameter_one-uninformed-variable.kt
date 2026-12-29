//! verdict: kotlinc 2.4.20 reject h=65414a5bdc7eaf1a CANNOT_INFER_PARAMETER_TYPE@8:13
//! tests: K10003 one-uninformed-variable
class Box<T>

fun <A, B> makeBoth(a: A): Box<B> = TODO()

fun useMakeBoth() {
    val p = makeBoth(1)
         // ^^^^^^^^^^^ K10003
}
