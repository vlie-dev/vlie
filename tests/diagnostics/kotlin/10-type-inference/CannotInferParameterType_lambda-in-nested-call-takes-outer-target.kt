//! tests: K10006 lambda-in-nested-call-takes-outer-target
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=9bdaefe49eee4847
// A call infers its nested argument calls with its own expected type, which
// gives a lambda in them its parameter types.
val pairs: Map<String, (String) -> Unit> = mapOf("" to { a -> }, "b" to { b -> })
val list: List<(String) -> Unit> = listOf({ a -> })
val lists: List<List<(String) -> Unit>> = listOf(listOf({ a -> }))
fun functions(): List<(Int) -> Unit> = listOf({ n -> })
