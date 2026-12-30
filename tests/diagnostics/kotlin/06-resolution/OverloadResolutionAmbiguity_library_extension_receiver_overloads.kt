//! verdict: kotlinc 2.5.0 accept h=42384b3123daea24 RETURN_VALUE_NOT_USED@6:12 RETURN_VALUE_NOT_USED@7:12 RETURN_VALUE_NOT_USED@8:7 RETURN_VALUE_NOT_USED@9:7
//! tests: K06008 library-extension-receiver-overloads
//! expect: none
class Args(val args: Array<String>)
fun use(a: Args, s: String, n: String) {
    a.args.contains("--x")
    a.args.contains("-${n.first()}")
    s.contains(n)
    s.contains(Any::class.simpleName!!)
}
