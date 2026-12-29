//! tests: K10005 non-null-part-of-parameter
//! expect: none
interface Source<T>

class Cell<T>(val source: Source<T & Any>)

fun <T : Any, S : T, C : Cell<S>> C.references(other: Cell<T>): C = this

fun <S : Any, C : Cell<S>> C.bounded(): C = this

fun <T : Any> linked(source: Source<T>, other: Cell<T>): Cell<T> = Cell(source).references(other)

fun known(source: Source<Int>): Cell<Int> = Cell(source).bounded()
