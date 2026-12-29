//! verdict: kotlinc 2.4.20 reject h=56d85f929eab87be ITERATOR_AMBIGUITY@3:5 SYNTAX@3:8 INITIALIZER_TYPE_MISMATCH@10:26
fun f(a: List<Int>) {
    for x in a { }
//~^ K01007 for
//~^^ K06004
//~^^^ K06004
//~^^^^ K06007
}

fun after() { val x: Int = "" }
//~^ K08001
