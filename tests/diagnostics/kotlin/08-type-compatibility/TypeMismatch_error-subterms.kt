//! verdict: kotlinc 2.4.20 reject h=ccb6f6ae40637336 UNRESOLVED_REFERENCE@4:21
//! tests: K08001 error-subterms
class Cell<T>(val value: T)
fun use(value: Cell<Missing>) {
//                  ^^^^^^^ K06001
    val text: Cell<String> = value
}
