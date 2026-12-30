//! expect: none
//! verdict: kotlinc 2.5.0 accept h=694a2d29fdf0825b
fun <T> two(first: () -> T, second: () -> T): T = TODO()
fun consume(f: () -> String) {}
fun use() {
    val a = two({ error("bad") }, { "good" })
    val b: () -> String = { error("bad") }
    val c = { error("bad") }
    consume { error("bad") }
    val d = two({ error("bad") }, { 1 })
    val e = two({ 1 }, { error("bad") })
    val f = two({ error("bad") }, { error("bad") })
}
