//! verdict: kotlinc 2.4.20 reject h=1fd93592aef9878f ITERATOR_AMBIGUITY@3:15 UNRESOLVED_REFERENCE@3:15 SYNTAX@3:20 SYNTAX@6:1 INITIALIZER_TYPE_MISMATCH@8:26
fun f(a: List<Int>) {
    for (x in a { }
//~^ K06007
//~^^ K01001 for-header
}

fun after() { val x: Int = "" }
//~^ K08001
//~^^ K01003
