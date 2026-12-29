//! tests: K10006 function-parameter-overload
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=49e54d9d5954d550
// An argument that is no function rules out a parameter of a function type, and
// a function literal prefers one over a type parameter.
fun <V> put(v: V): String = ""
fun <V> put(v: () -> V): Int = 1
fun a() { val x: String = put("a"); val y: Int = put { "a" }; val z: Int = put({ 1 }) }
fun b() { val l = buildList { add("one"); val s = get(0); println(s) } }
