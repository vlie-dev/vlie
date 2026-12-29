//! tests: K10005 non-null-part-of-parameter
//! tests: K10003 non-null-part-of-parameter
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=ed70b8793e80e061
interface Source<T>

class Cell<T>(val source: Source<T & Any>)

fun <T : Any, S : T, C : Cell<S>> C.references(other: Cell<T>): C = this

fun <S : Any, C : Cell<S>> C.bounded(): C = this

fun <T : Any> linked(source: Source<T>, other: Cell<T>): Cell<T> = Cell(source).references(other)

fun known(source: Source<Int>): Cell<Int> = Cell(source).bounded()
