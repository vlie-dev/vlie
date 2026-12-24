//! expect: none
class Args(val args: Array<String>)
fun use(a: Args, s: String, n: String) {
    a.args.contains("--x")
    a.args.contains("-${n.first()}")
    s.contains(n)
    s.contains(Any::class.simpleName!!)
}
