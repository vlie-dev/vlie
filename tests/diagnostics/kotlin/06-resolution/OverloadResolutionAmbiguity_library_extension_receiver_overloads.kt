//! verdict: kotlinc 2.4.20 accept h=42384b3123daea24
//! tests: K06008 library-extension-receiver-overloads
//! expect: none
class Args(val args: Array<String>)
fun use(a: Args, s: String, n: String) {
    a.args.contains("--x")
    a.args.contains("-${n.first()}")
    s.contains(n)
    s.contains(Any::class.simpleName!!)
}
