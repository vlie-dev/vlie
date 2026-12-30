fun f() {
    val   a=1
    «val   b=2+3»
    val   c=4
    // leading comment
    «val   d=5+6» // trailing comment
    val   e=7+«8» // end
    «println( a,b )»
}
val   x=1
«val   y=2»
// a boundary in«side a line» comment
val   z=3
fun g() {
    foo(a+b /* a boundary inside a mo«ved comment */»
    ,c)
    val   w=5
}
